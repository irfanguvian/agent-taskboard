import { FormEvent, useState } from "react";
import AgentRow, { AgentGroup, useRowRequest } from "./AgentRow";
import { NeedButton, getNeedText } from "./NeedsYou";
import { HerdrPane, Project, Session, sendRequest } from "./api";
import { Look } from "./icons";
import { getPaneLook, getPaneTitle, getProjectName, getRunLook, getRunProject } from "./runs";

interface NeedAnswerProps {
  testId: string;
  look: Look;
  title: string;
  question: string | null | undefined;
  quick: string[];
  project: string;
  ramMb: number | null | undefined;
  waitingSince: number | null | undefined;
  onAnswer: (text: string) => Promise<string | null>;
  onStartAgain?: () => Promise<string | null>;
  onOpen: () => void;
  onChanged: () => void;
  onToast: (text: string) => void;
}

function NeedAnswer({ testId, look, title, question, quick, project, ramMb, waitingSince, onAnswer, onStartAgain, onOpen, onChanged, onToast }: NeedAnswerProps) {
  const [answer, setAnswer] = useState("");
  const { isBusy, failure, runRequest } = useRowRequest({ onChanged, onToast });

  async function sendAnswer(event: FormEvent) {
    event.preventDefault();
    const words = answer.trim();
    if (words === "") return;
    const isSent = await runRequest(() => onAnswer(words), "Answer Sent");
    if (isSent) setAnswer((current) => (current === answer ? "" : current));
  }

  const actions = onStartAgain ? (
    <button type="button" className="btn" disabled={isBusy} onClick={() => runRequest(onStartAgain, "Starts Again")}>
      Start Again
    </button>
  ) : (
    <form className="agent-answer" onSubmit={sendAnswer}>
      {quick.map((text) => (
        <button key={text} type="button" className="btn" title={text} disabled={isBusy} onClick={() => runRequest(() => onAnswer(text), "Answer Sent")}>
          <span className="cut">{text}</span>
        </button>
      ))}
      <input
        className="input"
        aria-label={`Answer ${title}`}
        placeholder={quick.length > 0 ? "Or write your answer" : "Your answer"}
        enterKeyHint="send"
        value={answer}
        onChange={(event) => setAnswer(event.target.value)}
      />
    </form>
  );

  return (
    <AgentRow
      testId={testId}
      look={look}
      title={title}
      text={question ?? "It waits for your answer."}
      isAsking
      actions={actions}
      project={project}
      ramMb={ramMb}
      since={waitingSince}
      failure={failure}
      onOpen={onOpen}
    />
  );
}

interface HomeNeedsProps {
  needs: Session[];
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
  return (
    <AgentGroup
      name="Needs You"
      count={needs.length + panes.length + (reports > 0 ? 1 : 0)}
      empty={<p className="agent-quiet">Nobody waits for you.</p>}
    >
      {needs.map((session) =>
        session.dispatch ? (
          <NeedAnswer
            key={session.id}
            testId={`run-${session.id}`}
            look={getRunLook(session)}
            title={session.title}
            question={session.question}
            quick={session.quick ?? []}
            project={getRunProject(projects, session)}
            ramMb={session.ram_mb}
            waitingSince={session.waiting_since}
            onAnswer={(text) => sendRequest(`/api/sessions/${session.id}/send`, "POST", { text })}
            onStartAgain={session.run_state === "not_started" ? () => sendRequest(`/api/sessions/${session.id}/retry`, "POST") : undefined}
            onOpen={() => onOpenRun(session)}
            onChanged={onChanged}
            onToast={onToast}
          />
        ) : (
          <AgentRow
            key={session.id}
            testId={`need-${session.id}`}
            look="needs"
            title={session.title}
            text={getNeedText(session)}
            isAsking
            actions={<NeedButton session={session} fallbackLabel="Open" onFallback={() => onOpenSession(session.id)} />}
            project={session.parent?.title ?? groupNames.get(session.group_id)}
            ramMb={session.ram_mb}
            since={session.waiting_since}
            onOpen={() => onOpenSession(session.id)}
          />
        ),
      )}
      {panes.map((pane) => (
        <NeedAnswer
          key={pane.pane}
          testId={`pane-${pane.pane}`}
          look={getPaneLook(pane)}
          title={getPaneTitle(pane)}
          question={pane.question}
          quick={pane.quick ?? []}
          project={getProjectName(projects, pane.project_id, pane.cwd)}
          ramMb={pane.ram_mb}
          waitingSince={pane.waiting_since}
          onAnswer={(text) => sendRequest("/api/herdr/send", "POST", { pane: pane.pane, text })}
          onOpen={() => onOpenPane(pane)}
          onChanged={onChanged}
          onToast={onToast}
        />
      ))}
      {reports > 0 && (
        <AgentRow
          testId="audit-need"
          look="needs"
          title="Prompt Audit"
          text={reports === 1 ? "1 place has changes that wait for your yes." : `${reports} places have changes that wait for your yes.`}
          isAsking
          actions={
            <button type="button" className="btn" onClick={onOpenAudit}>
              Read Report
            </button>
          }
          project="Every project"
          hasDialog={false}
          onOpen={onOpenAudit}
        />
      )}
    </AgentGroup>
  );
}
