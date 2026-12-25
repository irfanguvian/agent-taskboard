import { FormEvent, useState } from "react";
import { NeedButton, NeedTicket } from "./NeedsYou";
import { HerdrPane, Project, Session, formatRunTime, sendRequest } from "./api";
import { getPaneTitle, getProjectName, getRunProject } from "./runs";

interface NeedAnswerProps {
  testId: string;
  title: string;
  question: string | null | undefined;
  quick: string[];
  place: string;
  waitingSince: number | null | undefined;
  onAnswer: (text: string) => Promise<string | null>;
  onStartAgain?: () => Promise<string | null>;
  onOpen: () => void;
  onChanged: () => void;
  onToast: (text: string) => void;
}

function NeedAnswer({ testId, title, question, quick, place, waitingSince, onAnswer, onStartAgain, onOpen, onChanged, onToast }: NeedAnswerProps) {
  const [answer, setAnswer] = useState("");
  const [isBusy, setIsBusy] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const since = waitingSince == null ? null : formatRunTime(Date.now() / 1000 - waitingSince);

  async function runRequest(request: () => Promise<string | null>, toast: string): Promise<boolean> {
    setIsBusy(true);
    const error = await request();
    setIsBusy(false);
    setFailure(error);
    if (error !== null) return false;
    onToast(toast);
    onChanged();
    return true;
  }

  async function sendAnswer(event: FormEvent) {
    event.preventDefault();
    const words = answer.trim();
    if (words === "") return;
    const isSent = await runRequest(() => onAnswer(words), "Answer Sent");
    if (isSent) setAnswer((current) => (current === answer ? "" : current));
  }

  return (
    <div className="need" data-testid={testId}>
      <div className="need-text">
        <span className="cell-title">{title}</span>
        <span className="cell-sub">{question ?? "It waits for your answer."}</span>
      </div>
      <span className="t-footnote need-since">{[place, since].filter(Boolean).join(" · ")}</span>
      <form onSubmit={sendAnswer}>
        {onStartAgain ? (
          <button type="button" className="btn btn-gray btn-sm" disabled={isBusy} onClick={() => runRequest(onStartAgain, "Starts Again")}>
            Start Again
          </button>
        ) : (
          <>
            {quick.map((text) => (
              <button
                key={text}
                type="button"
                className="btn btn-gray btn-sm"
                disabled={isBusy}
                onClick={() => runRequest(() => onAnswer(text), "Answer Sent")}
              >
                {text}
              </button>
            ))}
            <input
              className="input"
              aria-label={`Answer ${title}`}
              placeholder={quick.length > 0 ? "Or write your answer" : "Your answer"}
              value={answer}
              onChange={(event) => setAnswer(event.target.value)}
            />
            <button type="submit" className="btn btn-gray btn-sm">
              Send
            </button>
          </>
        )}
        <button type="button" className="btn btn-plain btn-sm" aria-label={`Open ${title}`} onClick={onOpen}>
          Open
        </button>
      </form>
      {failure !== null && (
        <p className="err" role="alert">
          {failure}
        </p>
      )}
    </div>
  );
}

interface AuditNeedProps {
  reports: number;
  onOpen: () => void;
}

function AuditNeed({ reports, onOpen }: AuditNeedProps) {
  return (
    <div className="need" data-testid="audit-need">
      <div className="need-text">
        <span className="cell-title">Prompt Audit</span>
        <span className="cell-sub">
          {reports === 1 ? "1 place has changes that wait for your yes." : `${reports} places have changes that wait for your yes.`}
        </span>
      </div>
      <button type="button" className="btn btn-gray btn-sm" aria-label="Open Prompt Audit" onClick={onOpen}>
        Open
      </button>
    </div>
  );
}

interface HomeNeedsProps {
  needs: Session[] | null;
  panes: HerdrPane[];
  reports: number;
  projects: Project[] | null;
  groupNames: Map<number, string>;
  onOpenAudit: () => void;
  onOpenRun: (session: Session) => void;
  onOpenPane: (pane: HerdrPane) => void;
  onOpenSession: (id: number) => void;
  onChanged: () => void;
  onToast: (text: string) => void;
}

export default function HomeNeeds({
  needs,
  panes,
  reports,
  projects,
  groupNames,
  onOpenAudit,
  onOpenRun,
  onOpenPane,
  onOpenSession,
  onChanged,
  onToast,
}: HomeNeedsProps) {
  const count = (needs?.length ?? 0) + panes.length + (reports > 0 ? 1 : 0);
  return (
    <section className="home-part is-needs" aria-label="Needs You">
      <div className="part-head">
        <h2 className="t-headline">Needs You</h2>
        {needs !== null && <span className="t-footnote subtle num">{count}</span>}
      </div>
      {needs === null && <div className="skel part-skel" />}
      {needs !== null && count === 0 && (
        <div className="card card-flush">
          <p className="part-empty">Nobody waits for you.</p>
        </div>
      )}
      {needs !== null && count > 0 && (
        <div className="needs">
          {needs.map((session) =>
            session.dispatch ? (
              <NeedAnswer
                key={session.id}
                testId={`run-${session.id}`}
                title={session.title}
                question={session.question}
                quick={session.quick ?? []}
                place={getRunProject(projects, session)}
                waitingSince={session.waiting_since}
                onAnswer={(text) => sendRequest(`/api/sessions/${session.id}/send`, "POST", { text })}
                onStartAgain={
                  session.run_state === "not_started" ? () => sendRequest(`/api/sessions/${session.id}/retry`, "POST") : undefined
                }
                onOpen={() => onOpenRun(session)}
                onChanged={onChanged}
                onToast={onToast}
              />
            ) : (
              <NeedTicket key={session.id} session={session} place={session.parent?.title ?? groupNames.get(session.group_id)}>
                <NeedButton session={session} fallbackLabel="Open" onFallback={() => onOpenSession(session.id)} />
              </NeedTicket>
            ),
          )}
          {panes.map((pane) => (
            <NeedAnswer
              key={pane.pane}
              testId={`pane-${pane.pane}`}
              title={getPaneTitle(pane)}
              question={pane.question}
              quick={pane.quick ?? []}
              place={getProjectName(projects, pane.project_id, pane.cwd)}
              waitingSince={pane.waiting_since}
              onAnswer={(text) => sendRequest("/api/herdr/send", "POST", { pane: pane.pane, text })}
              onOpen={() => onOpenPane(pane)}
              onChanged={onChanged}
              onToast={onToast}
            />
          ))}
          {reports > 0 && <AuditNeed reports={reports} onOpen={onOpenAudit} />}
        </div>
      )}
    </section>
  );
}
