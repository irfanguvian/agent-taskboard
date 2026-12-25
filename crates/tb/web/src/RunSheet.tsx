import { FormEvent, ReactNode, useState } from "react";
import AuditReport from "./AuditReport";
import SessionTerminal from "./SessionTerminal";
import Sheet from "./Sheet";
import SlashField from "./SlashField";
import Terminal from "./Terminal";
import { Answer, HerdrPane, OlderResult, Project, Session, SessionVerdict, StartedRun, approveAudit, sendRequest } from "./api";
import { Icon } from "./icons";
import { formatMoment } from "./moments";
import { getPaneTitle, getPaneWhere, getResultText, getRunWhere, isNeedingYou, isPaneReady, isRunReady, isWaitingReport } from "./runs";

export type RunView = "overview" | "terminal";

const READ_AND_APPROVE = "Read the report, then press Approve. Or write which points you want, like: yes, but only 1 and 3.";
const IN_LINE = "Nothing. This place is in line and goes on by itself, two run at a time.";

const VIEWS: { id: RunView; label: string }[] = [
  { id: "overview", label: "Overview" },
  { id: "terminal", label: "Terminal" },
];

interface RunFrameProps {
  testId: string;
  title: string;
  where: string;
  folder: string;
  isClosed?: boolean;
  firstView: RunView;
  overview: ReactNode;
  terminal: ReactNode;
  failure: string | null;
  quick?: string[];
  isAudit?: boolean;
  canSend?: boolean;
  tools?: ReactNode;
  onOpenInHerdr: () => void;
  onApprove?: () => Promise<boolean>;
  onStartAgain?: () => Promise<boolean>;
  onSend: (text: string) => Promise<boolean>;
  onToast: (text: string) => void;
  onClose: () => void;
}

function RunFrame({
  testId,
  title,
  where,
  folder,
  isClosed = false,
  firstView,
  overview,
  terminal,
  failure,
  quick = [],
  isAudit = false,
  canSend = true,
  tools,
  onOpenInHerdr,
  onApprove,
  onStartAgain,
  onSend,
  onToast,
  onClose,
}: RunFrameProps) {
  const [view, setView] = useState(firstView);
  const [message, setMessage] = useState("");
  const [isBusy, setIsBusy] = useState(false);

  async function runRequest(request: () => Promise<boolean>, toast: string): Promise<boolean> {
    setIsBusy(true);
    const isDone = await request();
    setIsBusy(false);
    if (isDone) onToast(toast);
    return isDone;
  }

  async function reply(text: string) {
    const words = text.trim();
    if (words === "") return;
    const isSent = await runRequest(() => onSend(words), `Sent: ${words.length > 24 ? `${words.slice(0, 22)}…` : words}`);
    if (!isSent) return;
    setView("terminal");
    setMessage((current) => (current === text ? "" : current));
  }

  function sendMessage(event: FormEvent) {
    event.preventDefault();
    reply(message);
  }

  return (
    <Sheet label={title} testId={testId} isBottom onClose={onClose}>
      <div className="run-head">
        <div className="detail-title">
          <h2 className="t-title">{title}</h2>
          <p className="t-footnote subtle">{where}</p>
        </div>
        {tools}
        {!isClosed && (
          <button type="button" className="btn btn-tinted btn-sm" onClick={onOpenInHerdr}>
            <Icon name="terminal" />
            Open in herdr
          </button>
        )}
        <button type="button" className="icon-btn" aria-label="Close" title="Close" onClick={onClose}>
          <Icon name="x" />
        </button>
        {failure !== null && (
          <p className="err" role="alert">
            {failure}
          </p>
        )}
      </div>
      {overview !== null && (
        <div className="seg run-views" role="group" aria-label="Run view">
          {VIEWS.map((entry) => (
            <button key={entry.id} type="button" aria-pressed={view === entry.id} onClick={() => setView(entry.id)}>
              {entry.label}
            </button>
          ))}
        </div>
      )}
      <div className="run-body">
        {overview !== null && (
          <div className="run-overview" hidden={view !== "overview"}>
            {overview}
          </div>
        )}
        <div className="view-panel view-terminal" hidden={overview !== null && view !== "terminal"}>
          {terminal}
        </div>
      </div>
      {!isClosed && onStartAgain && (
        <div className="reply">
          <button type="button" className="btn btn-tinted" disabled={isBusy} onClick={() => runRequest(onStartAgain, "Starts Again")}>
            Start Again
          </button>
        </div>
      )}
      {!isClosed && canSend && (
        <form className="reply" onSubmit={sendMessage}>
          {quick.map((text) => (
            <button key={text} type="button" className="btn btn-gray" disabled={isBusy} onClick={() => reply(text)}>
              {text}
            </button>
          ))}
          {onApprove && (
            <button type="button" className="btn btn-tinted" disabled={isBusy} onClick={() => runRequest(onApprove, "Changes Approved")}>
              Approve
            </button>
          )}
          {quick.length === 0 && !isAudit && (
            <>
              <button type="button" className="btn btn-tinted" disabled={isBusy} onClick={() => reply("Commit and push it")}>
                Commit and Push
              </button>
              <button type="button" className="btn btn-gray" disabled={isBusy} onClick={() => reply("Continue")}>
                Continue
              </button>
            </>
          )}
          <SlashField
            className="input"
            ariaLabel="Message"
            placeholder="Tell it something · / for skills"
            repo={folder}
            opensUp
            value={message}
            onValueChange={setMessage}
          />
          <button type="submit" className="btn" disabled={isBusy || message.trim() === ""}>
            Send
          </button>
        </form>
      )}
    </Sheet>
  );
}

interface RunOverviewProps {
  verdict: SessionVerdict | null | undefined;
  needs: string | null | undefined;
  older?: OlderResult[];
  children?: ReactNode;
}

function RunOverview({ verdict, needs, older = [], children }: RunOverviewProps) {
  return (
    <>
      <div className="card">
        <p>
          <b>Verdict: </b>
          {verdict ? getResultText(verdict) : "Not finished yet."}
        </p>
      </div>
      <div className="card">
        <h3 className="t-footnote subtle">What I need from you</h3>
        <p>{needs ?? "Nothing."}</p>
      </div>
      {children}
      {older.length > 0 && (
        <div className="card">
          <h3 className="t-footnote subtle">Older results of this button</h3>
          <ul>
            {older.map((result) => (
              <li key={result.id}>
                {formatMoment(result.at)}: {getResultText(result)}
              </li>
            ))}
          </ul>
        </div>
      )}
    </>
  );
}

interface RunToolsProps {
  session: Session;
  projects: Project[] | null;
  isBusy: boolean;
  onMove: (projectId: number) => void;
  onEnd: () => void;
}

function RunTools({ session, projects, isBusy, onMove, onEnd }: RunToolsProps) {
  const isKnown = projects?.some((project) => project.id === session.project_id) ?? false;
  return (
    <>
      {!session.audit && (
        <>
          <span className="t-footnote subtle">Move to</span>
          <span className="target">
            <select
              aria-label="Move to another project"
              disabled={isBusy}
              value={session.project_id ?? ""}
              onChange={(event) => onMove(Number(event.target.value))}
            >
              {!isKnown && (
                <option value={session.project_id ?? ""} disabled>
                  Choose a Project
                </option>
              )}
              {(projects ?? []).map((project) => (
                <option key={project.id} value={project.id}>
                  {project.name}
                </option>
              ))}
            </select>
          </span>
        </>
      )}
      <button type="button" className="btn btn-gray btn-sm" disabled={isBusy} onClick={onEnd}>
        {isRunReady(session) ? "Done" : "Stop"}
      </button>
    </>
  );
}

interface RunSheetProps {
  session: Session;
  projects: Project[] | null;
  isInLine: boolean;
  firstView: RunView;
  onMove: (sessionId: number, projectId: number) => Promise<Answer<StartedRun>>;
  onMoved: (session: Session) => void;
  onChanged: () => void;
  onToast: (text: string) => void;
  onClose: () => void;
}

export default function RunSheet({ session, projects, isInLine, firstView, onMove, onMoved, onChanged, onToast, onClose }: RunSheetProps) {
  const [failure, setFailure] = useState<string | null>(null);
  const [isBusy, setIsBusy] = useState(false);
  const isClosed = session.closed || session.phase === "done";
  const isReport = isWaitingReport(session);
  const wantsApproval = isReport && !isInLine;
  const hasFailedStart = session.run_state === "not_started";
  const projectId = session.project_id;
  const needs = session.verdict?.needs ?? (wantsApproval ? READ_AND_APPROVE : null);

  async function runRequest(request: Promise<string | null>): Promise<boolean> {
    const error = await request;
    setFailure(error);
    if (error === null) onChanged();
    return error === null;
  }

  function runAction(path: string, body?: unknown): Promise<boolean> {
    return runRequest(sendRequest(`/api/sessions/${session.id}/${path}`, "POST", body));
  }

  async function moveRun(projectId: number) {
    setIsBusy(true);
    const answer = await onMove(session.id, projectId);
    setIsBusy(false);
    setFailure(answer.error);
    if (answer.body !== null) onMoved(answer.body.session);
  }

  async function endRun() {
    const isReady = isRunReady(session);
    setIsBusy(true);
    const isEnded = await runAction("done");
    setIsBusy(false);
    if (!isEnded) return;
    if (!isReady) onToast("Stopped");
    onClose();
  }

  return (
    <RunFrame
      testId="run-sheet"
      title={session.title}
      where={getRunWhere(session)}
      folder={session.repo}
      isClosed={isClosed}
      firstView={firstView}
      overview={
        <RunOverview
          verdict={session.verdict}
          needs={isNeedingYou(session) ? session.question : isInLine ? IN_LINE : needs}
          older={session.older}
        >
          {session.audit && session.verdict && <AuditReport key={session.verdict.at} sessionId={session.id} />}
        </RunOverview>
      }
      terminal={<SessionTerminal session={session} />}
      failure={failure}
      quick={session.quick}
      isAudit={Boolean(session.audit)}
      canSend={session.run_state !== "starting" && !hasFailedStart}
      tools={!isClosed && <RunTools session={session} projects={projects} isBusy={isBusy} onMove={moveRun} onEnd={endRun} />}
      onOpenInHerdr={() => runAction("focus")}
      onApprove={wantsApproval && projectId != null ? () => runRequest(approveAudit(projectId)) : undefined}
      onStartAgain={hasFailedStart ? () => runAction("retry") : undefined}
      onSend={(text) => runAction("send", { text })}
      onToast={onToast}
      onClose={onClose}
    />
  );
}

interface PaneSheetProps {
  pane: HerdrPane;
  onChanged: () => void;
  onToast: (text: string) => void;
  onClose: () => void;
}

export function PaneSheet({ pane, onChanged, onToast, onClose }: PaneSheetProps) {
  const [failure, setFailure] = useState<string | null>(null);
  const [firstView] = useState<RunView>(() => (isPaneReady(pane) ? "overview" : "terminal"));

  async function runAction(path: string, body?: { text: string }): Promise<boolean> {
    const error = await sendRequest(`/api/herdr/${path}`, "POST", { pane: pane.pane, ...body });
    setFailure(error);
    if (error === null) onChanged();
    return error === null;
  }

  async function markRead() {
    if (await runAction("done")) onClose();
  }

  return (
    <RunFrame
      testId="pane-sheet"
      title={getPaneTitle(pane)}
      where={getPaneWhere(pane)}
      folder={pane.cwd}
      firstView={firstView}
      overview={<RunOverview verdict={pane.verdict} needs={pane.question ?? pane.verdict?.needs} />}
      tools={
        isPaneReady(pane) && (
          <button type="button" className="btn btn-gray btn-sm" onClick={markRead}>
            Done
          </button>
        )
      }
      terminal={<Terminal key={pane.pane} pane={pane.pane} />}
      failure={failure}
      quick={pane.quick}
      onOpenInHerdr={() => runAction("focus")}
      onSend={(text) => runAction("send", { text })}
      onToast={onToast}
      onClose={onClose}
    />
  );
}
