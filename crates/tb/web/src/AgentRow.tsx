import { MouseEvent, ReactNode, useRef, useState } from "react";
import { formatRam, formatRunTime } from "./api";
import { Glyph, Look } from "./icons";

const DAY_SECONDS = 86_400;

function formatAge(at: number): string {
  const seconds = Date.now() / 1000 - at;
  return seconds < DAY_SECONDS ? formatRunTime(seconds) : `${Math.floor(seconds / DAY_SECONDS)}d`;
}

interface RowRequestOptions {
  onChanged: () => void;
  onToast?: (text: string) => void;
}

export function useRowRequest({ onChanged, onToast }: RowRequestOptions) {
  const [isBusy, setIsBusy] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);

  async function runRequest(request: () => Promise<string | null>, toast?: string): Promise<boolean> {
    setIsBusy(true);
    const error = await request();
    setIsBusy(false);
    setFailure(error);
    if (error !== null) return false;
    if (toast !== undefined) onToast?.(toast);
    onChanged();
    return true;
  }

  return { isBusy, failure, runRequest };
}

interface AgentGroupProps {
  name: string;
  count?: number;
  empty?: ReactNode;
  spokenEmpty?: string;
  children?: ReactNode;
}

export function AgentGroup({ name, count, empty, spokenEmpty, children }: AgentGroupProps) {
  const hasRows = count !== undefined && count > 0;
  if (!hasRows && spokenEmpty !== undefined) {
    return (
      <section className="sr-only" aria-label={name}>
        <h2>{name}</h2>
        <p>{spokenEmpty}</p>
      </section>
    );
  }
  if (!hasRows && empty === undefined) return null;
  return (
    <section aria-label={name}>
      <h2 className="agent-group">
        {name}{" "}
        {count !== undefined && <span className="num">{count}</span>}
      </h2>
      {hasRows ? <ul>{children}</ul> : empty}
    </section>
  );
}

interface AgentRowProps {
  testId: string;
  look: Look;
  lastStepAt?: number | null;
  title: string;
  text: string;
  word?: string | null;
  note?: string;
  isLive?: boolean;
  isAsking?: boolean;
  actions?: ReactNode;
  hasLateActions?: boolean;
  project?: string;
  ramMb?: number | null;
  isAsleep?: boolean;
  since?: number | null;
  failure?: string | null;
  hasDialog?: boolean;
  onOpen?: () => void;
}

export default function AgentRow({
  testId,
  look,
  lastStepAt,
  title,
  text,
  word,
  note,
  isLive = false,
  isAsking = false,
  actions,
  hasLateActions = false,
  project,
  ramMb,
  isAsleep = false,
  since,
  failure = null,
  hasDialog = true,
  onOpen,
}: AgentRowProps) {
  const titleRef = useRef<HTMLButtonElement>(null);
  const ram = isAsleep ? "asleep" : ramMb == null ? null : formatRam(ramMb);
  const age = since == null ? null : formatAge(since);
  const shownWord = word === undefined ? null : (word ?? "Finished");

  function openByRow(event: MouseEvent<HTMLElement>) {
    if ((event.target as Element).closest("a, button, input")) return;
    titleRef.current?.focus({ preventScroll: true });
    onOpen?.();
  }

  return (
    <li
      className="agent-row"
      data-testid={testId}
      data-asking={isAsking}
      data-acting={actions !== undefined && !hasLateActions}
      onClick={onOpen && openByRow}
    >
      <Glyph look={look} lastStepAt={lastStepAt} />
      {onOpen ? (
        <button
          ref={titleRef}
          type="button"
          className="agent-title cut"
          aria-label={`Open ${title}`}
          aria-haspopup={hasDialog ? "dialog" : undefined}
          title={title}
          onClick={onOpen}
        >
          {title}
        </button>
      ) : (
        <span className="agent-title cut" title={title}>
          {title}
        </span>
      )}
      <span className="agent-text">
        <span className={isLive ? "cut mono" : "cut"} title={shownWord === null ? text : `${shownWord} ${text}`}>
          {shownWord !== null && (
            <>
              <b className="word" data-word={word ?? undefined}>
                {shownWord}
              </b>{" "}
            </>
          )}
          {text}
        </span>
        {note !== undefined && <span className="agent-note">{note}</span>}
      </span>
      {actions !== undefined && (
        <div className="agent-actions" data-late={hasLateActions}>
          {actions}
        </div>
      )}
      <span className="agent-where">
        {project && (
          <span className="agent-project cut" title={project}>
            {project}
          </span>
        )}
        {project && age !== null && <span className="sr-only"> · </span>}
        {age !== null && <span className="agent-age num">{age}</span>}
      </span>
      {ram !== null && <span className="agent-ram num">{ram}</span>}
      {failure !== null && (
        <p className="err" role="alert">
          {failure}
        </p>
      )}
    </li>
  );
}
