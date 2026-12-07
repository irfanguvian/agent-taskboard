import { FormEvent, useState } from "react";
import CopyText from "./CopyText";
import Terminal from "./Terminal";
import { Icon } from "./icons";
import { PHASES, PHASE_LABELS, Session, sendRequest } from "./api";

interface DetailProps {
  session: Session;
  groupName: string;
  onChanged: () => void;
}

function getClaudeSessionIds(session: Session): string[] {
  const { claude_session_id, claude_session_ids } = session;
  return [...new Set(claude_session_id ? [...claude_session_ids, claude_session_id] : claude_session_ids)];
}

export default function Detail({ session, groupName, onChanged }: DetailProps) {
  const [message, setMessage] = useState("");
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const claudeSessionIds = getClaudeSessionIds(session);
  const currentPhaseIndex = PHASES.indexOf(session.phase);

  async function runAction(path: string, body?: unknown): Promise<boolean> {
    setBusy(true);
    const error = await sendRequest(`/api/sessions/${session.id}/${path}`, "POST", body);
    setBusy(false);
    setFailure(error);
    if (error === null) onChanged();
    return error === null;
  }

  async function sendMessage(event: FormEvent) {
    event.preventDefault();
    if (message.trim() === "") return;
    if (await runAction("send", { text: message })) setMessage("");
  }

  return (
    <section className="card detail" data-testid="detail" aria-label={`Session ${session.title}`}>
      <div className="card-head">
        <div>
          <h2 className="card-title">{session.title}</h2>
          <p className="t-footnote subtle">{groupName}</p>
        </div>
        <div className="actions">
          {session.queued && session.error && (
            <button type="button" className="btn btn-gray btn-sm" disabled={busy} onClick={() => runAction("retry")}>
              Retry
            </button>
          )}
          {session.phase !== "done" && (
            <button type="button" className="btn btn-sm" disabled={busy} onClick={() => runAction("done")}>
              Done
            </button>
          )}
        </div>
      </div>

      {failure !== null && (
        <p className="err" role="alert">
          {failure}
        </p>
      )}
      {session.error && <p className="err">{session.error}</p>}

      {session.agent_name ? (
        <Terminal key={session.id} sessionId={session.id} />
      ) : (
        <p className="subtle">The live terminal shows here once the session starts.</p>
      )}

      <ol className="steps" aria-label="Phases">
        {PHASES.map((phase, index) => (
          <li
            key={phase}
            className="t-footnote"
            data-current={String(phase === session.phase)}
            data-passed={String(index < currentPhaseIndex)}
            aria-current={phase === session.phase ? "step" : undefined}
          >
            {PHASE_LABELS[phase]}
          </li>
        ))}
      </ol>

      <dl className="facts">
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
        <dt>Pages</dt>
        <dd>
          {session.pages.length === 0 ? (
            <span className="subtle">no pages yet</span>
          ) : (
            <ul className="page-links">
              {session.pages.map((page) => (
                <li key={page.id}>
                  <a href={`/api/pages/${page.id}`} target="_blank" rel="noopener noreferrer">
                    {page.path}
                    <Icon name="external" />
                  </a>
                  <span className={`pill ${page.state === "live" ? "hue-mint" : "hue-gray"}`}>{page.state}</span>
                </li>
              ))}
            </ul>
          )}
        </dd>
      </dl>

      <div className="copies">
        <CopyText label="Focus" text={session.copy.focus} testId="copy-focus" emptyText="no agent pane yet" />
        <CopyText label="Resume" text={session.copy.resume} testId="copy-resume" emptyText="no claude session yet" />
      </div>

      <form className="inline-form send-form" onSubmit={sendMessage}>
        <input
          className="input"
          aria-label="Message to the session"
          placeholder="Send a message to this session"
          value={message}
          onChange={(event) => setMessage(event.target.value)}
        />
        <button type="submit" className="btn btn-tinted" disabled={busy || message.trim() === ""}>
          <Icon name="send" />
          Send
        </button>
      </form>
    </section>
  );
}
