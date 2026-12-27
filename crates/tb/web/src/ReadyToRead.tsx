import AgentRow, { AgentGroup, useRowRequest } from "./AgentRow";
import { HerdrPane, Project, Session, SessionVerdict, sendRequest } from "./api";
import { Look } from "./icons";
import { getPaneLook, getPaneTitle, getProjectName, getRunLook, getRunProject } from "./runs";

function getOlderText(older: number): string | undefined {
  return older === 0 ? undefined : `${older} older ${older === 1 ? "result" : "results"}`;
}

interface ReadyRowProps {
  testId: string;
  look: Look;
  title: string;
  verdict: SessionVerdict | null | undefined;
  older?: number;
  project: string;
  ramMb: number | null | undefined;
  isAsleep?: boolean;
  onCommit?: () => Promise<string | null>;
  onDone: () => Promise<string | null>;
  onOpen: () => void;
  onChanged: () => void;
  onToast: (text: string) => void;
}

function ReadyRow({ testId, look, title, verdict, older = 0, project, ramMb, isAsleep, onCommit, onDone, onOpen, onChanged, onToast }: ReadyRowProps) {
  const { isBusy, failure, runRequest } = useRowRequest({ onChanged, onToast });
  return (
    <AgentRow
      testId={testId}
      look={look}
      title={title}
      word={verdict?.word ?? null}
      text={verdict?.text ?? ""}
      note={getOlderText(older)}
      actions={
        <>
          {onCommit && (
            <button type="button" className="btn" disabled={isBusy} onClick={() => runRequest(onCommit, "Sent: Commit and Push")}>
              Commit and Push
            </button>
          )}
          <button type="button" className="btn" disabled={isBusy} onClick={() => runRequest(onDone)}>
            Done
          </button>
        </>
      }
      hasLateActions
      project={project}
      ramMb={ramMb}
      isAsleep={isAsleep}
      since={verdict?.at}
      failure={failure}
      onOpen={onOpen}
    />
  );
}

interface ReadyToReadProps {
  runs: Session[];
  panes: HerdrPane[];
  projects: Project[] | null;
  onOpenRun: (session: Session) => void;
  onOpenPane: (pane: HerdrPane) => void;
  onChanged: () => void;
  onToast: (text: string) => void;
}

export default function ReadyToRead({ runs, panes, projects, onOpenRun, onOpenPane, onChanged, onToast }: ReadyToReadProps) {
  return (
    <AgentGroup name="Ready to Read" count={runs.length + panes.length} spokenEmpty="Nothing to read.">
      {runs.map((session) => (
        <ReadyRow
          key={session.id}
          testId={`run-${session.id}`}
          look={getRunLook(session)}
          title={session.title}
          verdict={session.verdict}
          older={session.older?.length}
          project={getRunProject(projects, session)}
          ramMb={session.ram_mb}
          isAsleep={session.asleep}
          onCommit={session.code ? () => sendRequest(`/api/sessions/${session.id}/send`, "POST", { text: "Commit and push it" }) : undefined}
          onDone={() => sendRequest(`/api/sessions/${session.id}/done`, "POST")}
          onOpen={() => onOpenRun(session)}
          onChanged={onChanged}
          onToast={onToast}
        />
      ))}
      {panes.map((pane) => (
        <ReadyRow
          key={pane.pane}
          testId={`pane-${pane.pane}`}
          look={getPaneLook(pane)}
          title={getPaneTitle(pane)}
          verdict={pane.verdict}
          project={getProjectName(projects, pane.project_id, pane.cwd)}
          ramMb={pane.ram_mb}
          onDone={() => sendRequest("/api/herdr/done", "POST", { pane: pane.pane })}
          onOpen={() => onOpenPane(pane)}
          onChanged={onChanged}
          onToast={onToast}
        />
      ))}
    </AgentGroup>
  );
}
