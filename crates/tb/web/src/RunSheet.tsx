import { ReactNode, useState } from "react";
import AgentFiles from "./AgentFiles";
import AgentPages from "./AgentPages";
import AuditReport from "./AuditReport";
import { BigLine } from "./Overview";
import SessionTerminal from "./SessionTerminal";
import Sheet from "./Sheet";
import WarmTerminal from "./WarmTerminal";
import { Answer, HerdrPane, OlderResult, Project, Session, SessionVerdict, StartedRun, approveAudit, sendRequest } from "./api";
import { Glyph, Icon, Look } from "./icons";
import { formatMoment } from "./moments";
import {
  getPaneLabel,
  getPaneLook,
  getPaneTitle,
  getPaneWhere,
  getResultText,
  getRunDoing,
  getRunLabel,
  getRunLook,
  getRunWhere,
  isNeedingYou,
  isPaneReady,
  isRunReady,
  isWaitingReport,
} from "./runs";
import useKeys from "./useKeys";

export type RunView = "overview" | "terminal";

const READ_AND_APPROVE = "Read the report, then press Approve. Or write in the terminal which points you want, like: yes, but only 1 and 3.";
const IN_LINE = "Nothing. This place is in line and goes on by itself, two run at a time.";

const VIEWS: { id: RunView; label: string }[] = [
  { id: "overview", label: "Overview" },
  { id: "terminal", label: "Terminal" },
];

interface RunFrameProps {
  testId: string;
  place: number | string;
  look: Look;
  lastStepAt?: number | null;
  title: string;
  where: string;
  firstView: RunView;
  files: ReactNode;
  overview: ReactNode;
  pages: ReactNode;
  terminal: ReactNode;
  failure: string | null;
  tools: ReactNode;
  onClose: () => void;
}

function RunFrame({ testId, place, look, lastStepAt, title, where, firstView, files, overview, pages, terminal, failure, tools, onClose }: RunFrameProps) {
  const [shown, setShown] = useState({ place, view: firstView });
  if (shown.place !== place) setShown({ place, view: firstView });
  const { view } = shown;

  function showView(next: RunView) {
    setShown({ place, view: next });
  }

  useKeys({ t: () => showView(view === "terminal" ? "overview" : "terminal") });

  return (
    <Sheet label={title} testId={testId} isBottom onClose={onClose}>
      <header className="popup-head">
        <Glyph look={look} lastStepAt={lastStepAt} />
        <h2 className="popup-title t-title cut" title={title}>
          {title}
        </h2>
        <span className="popup-where cut" data-look={look} title={where}>
          {where}
        </span>
        <span className="grow" />
        <div className="tabs" role="group" aria-label="Run view">
          {VIEWS.map((entry) => (
            <button key={entry.id} type="button" aria-pressed={view === entry.id} onClick={() => showView(entry.id)}>
              {entry.label}
            </button>
          ))}
        </div>
        {files}
        {tools}
        <button type="button" className="icon-btn" aria-label="Close" title="Close" onClick={onClose}>
          <Icon name="x" />
        </button>
      </header>
      {failure !== null && (
        <div className="popup-band">
          <p className="err" role="alert">
            {failure}
          </p>
        </div>
      )}
      <div className="popup-overview" hidden={view !== "overview"}>
        {overview}
        {view === "overview" && pages}
      </div>
      <div className="popup-terminal" hidden={view !== "terminal"}>
        {terminal}
      </div>
    </Sheet>
  );
}

interface RunOverviewProps {
  question: string | null | undefined;
  verdict: SessionVerdict | null | undefined;
  doing: string | null;
  state: string;
  needs: string | null | undefined;
  older?: OlderResult[];
  children?: ReactNode;
}

function RunOverview({ question, verdict, doing, state, needs, older = [], children }: RunOverviewProps) {
  const result = verdict && (
    <>
      {verdict.word !== null && (
        <b className="word" data-word={verdict.word}>
          {verdict.word}{" "}
        </b>
      )}
      {verdict.text}
    </>
  );
  return (
    <div className="popup-main">
      <BigLine said={question || result} doing={doing} state={state} />
      {!question && (
        <section>
          <h3>What I need from you</h3>
          <p>{needs ?? "Nothing."}</p>
        </section>
      )}
      {children}
      {older.length > 0 && (
        <section className="popup-story popup-older">
          <h3>Older results of this button</h3>
          <ol>
            {older.map((entry) => (
              <li key={entry.id}>
                <time>{formatMoment(entry.at)}</time>
                <span>{getResultText(entry)}</span>
              </li>
            ))}
          </ol>
        </section>
      )}
    </div>
  );
}

interface MoveSelectProps {
  projectId: number | null | undefined;
  projects: Project[] | null;
  isBusy: boolean;
  onMove: (projectId: number) => void;
}

function MoveSelect({ projectId, projects, isBusy, onMove }: MoveSelectProps) {
  const isKnown = projects?.some((project) => project.id === projectId) ?? false;
  return (
    <select
      className="input popup-move"
      aria-label="Move to another project"
      title="Move to another project"
      disabled={isBusy}
      value={projectId ?? ""}
      onChange={(event) => onMove(Number(event.target.value))}
    >
      {!isKnown && (
        <option value={projectId ?? ""} disabled>
          Choose a Project
        </option>
      )}
      {(projects ?? []).map((project) => (
        <option key={project.id} value={project.id}>
          {project.name}
        </option>
      ))}
    </select>
  );
}

function OpenInHerdr({ onOpen }: { onOpen: () => void }) {
  return (
    <button type="button" className="btn" onClick={onOpen}>
      Open in herdr
    </button>
  );
}

interface RunSheetProps {
  session: Session;
  projects: Project[] | null;
  isInLine: boolean;
  firstView: RunView;
  filesVersion: number;
  onMove: (sessionId: number, projectId: number) => Promise<Answer<StartedRun>>;
  onMoved: (session: Session) => void;
  onChanged: () => void;
  onToast: (text: string) => void;
  onClose: () => void;
}

export default function RunSheet({ session, projects, isInLine, firstView, filesVersion, onMove, onMoved, onChanged, onToast, onClose }: RunSheetProps) {
  const [failure, setFailure] = useState<{ sessionId: number; text: string } | null>(null);
  const [isBusy, setIsBusy] = useState(false);
  const isClosed = session.closed || session.phase === "done";
  const hasFailedStart = session.run_state === "not_started";
  const projectId = session.project_id;
  const approvableId = isWaitingReport(session) && !isInLine ? projectId : null;
  const needs = session.verdict?.needs ?? (approvableId == null ? null : READ_AND_APPROVE);

  function showFailure(text: string | null) {
    setFailure(text === null ? null : { sessionId: session.id, text });
  }

  async function runRequest(request: Promise<string | null>, toast?: string): Promise<boolean> {
    setIsBusy(true);
    const error = await request;
    setIsBusy(false);
    showFailure(error);
    if (error !== null) return false;
    if (toast) onToast(toast);
    onChanged();
    return true;
  }

  function runAction(path: string, toast?: string): Promise<boolean> {
    return runRequest(sendRequest(`/api/sessions/${session.id}/${path}`, "POST"), toast);
  }

  async function moveRun(nextProjectId: number) {
    setIsBusy(true);
    const answer = await onMove(session.id, nextProjectId);
    setIsBusy(false);
    showFailure(answer.error);
    if (answer.body !== null) onMoved(answer.body.session);
  }

  async function endRun() {
    if (await runAction("done", isRunReady(session) ? undefined : "Stopped")) onClose();
  }

  return (
    <RunFrame
      testId="run-sheet"
      place={session.id}
      look={getRunLook(session)}
      lastStepAt={session.activity?.at}
      title={session.title}
      where={getRunWhere(session)}
      firstView={firstView}
      files={<AgentFiles key={session.id} query={`session=${session.id}`} filesVersion={filesVersion} />}
      overview={
        <RunOverview
          question={isNeedingYou(session) ? session.question : null}
          verdict={session.verdict}
          doing={getRunDoing(session)}
          state={getRunLabel(session)}
          needs={isInLine ? IN_LINE : needs}
          older={session.older}
        >
          {session.audit && session.verdict && <AuditReport key={session.verdict.at} sessionId={session.id} />}
        </RunOverview>
      }
      pages={<AgentPages key={session.id} query={`session=${session.id}`} />}
      terminal={<SessionTerminal session={session} />}
      failure={failure?.sessionId === session.id ? failure.text : null}
      tools={
        !isClosed && (
          <>
            {!session.audit && <MoveSelect projectId={projectId} projects={projects} isBusy={isBusy} onMove={moveRun} />}
            {approvableId != null && (
              <button
                type="button"
                className="btn btn-primary"
                disabled={isBusy}
                onClick={() => runRequest(approveAudit(approvableId), "Changes Approved")}
              >
                Approve
              </button>
            )}
            {hasFailedStart && (
              <button type="button" className="btn btn-primary" disabled={isBusy} onClick={() => runAction("retry", "Starts Again")}>
                Start Again
              </button>
            )}
            <button type="button" className="btn" disabled={isBusy} onClick={endRun}>
              {isRunReady(session) ? "Done" : "Stop"}
            </button>
            <OpenInHerdr onOpen={() => runAction("focus")} />
          </>
        )
      }
      onClose={onClose}
    />
  );
}

interface PaneSheetProps {
  pane: HerdrPane;
  filesVersion: number;
  onChanged: () => void;
  onClose: () => void;
}

export function PaneSheet({ pane, filesVersion, onChanged, onClose }: PaneSheetProps) {
  const [failure, setFailure] = useState<{ pane: string; text: string } | null>(null);
  const [isBusy, setIsBusy] = useState(false);

  async function runAction(path: string): Promise<boolean> {
    setIsBusy(true);
    const error = await sendRequest(`/api/herdr/${path}`, "POST", { pane: pane.pane });
    setIsBusy(false);
    setFailure(error === null ? null : { pane: pane.pane, text: error });
    if (error === null) onChanged();
    return error === null;
  }

  async function markRead() {
    if (await runAction("done")) onClose();
  }

  return (
    <RunFrame
      testId="pane-sheet"
      place={pane.pane}
      look={getPaneLook(pane)}
      title={getPaneTitle(pane)}
      where={getPaneWhere(pane)}
      firstView={isPaneReady(pane) ? "overview" : "terminal"}
      files={<AgentFiles key={pane.pane} query={`pane=${encodeURIComponent(pane.pane)}`} filesVersion={filesVersion} />}
      overview={
        <RunOverview
          question={pane.question}
          verdict={pane.verdict}
          doing={null}
          state={getPaneLabel(pane)}
          needs={pane.verdict?.needs}
        />
      }
      pages={<AgentPages key={pane.pane} query={`pane=${encodeURIComponent(pane.pane)}`} />}
      terminal={<WarmTerminal key={pane.pane} pane={pane.pane} />}
      failure={failure?.pane === pane.pane ? failure.text : null}
      tools={
        <>
          {isPaneReady(pane) && (
            <button type="button" className="btn" disabled={isBusy} onClick={markRead}>
              Done
            </button>
          )}
          <OpenInHerdr onOpen={() => runAction("focus")} />
        </>
      }
      onClose={onClose}
    />
  );
}
