import { useEffect, useState } from "react";
import ButtonCards, { PressAnswer } from "./ButtonCards";
import HomeNeeds from "./HomeNeeds";
import QueuedList from "./QueuedList";
import ReadyToRead from "./ReadyToRead";
import Reminders from "./Reminders";
import RunningList from "./RunningList";
import SendBox from "./SendBox";
import { HerdrPane, Project, Reminder, Session, Status, TaskButton } from "./api";
import { isPaneNeedingYou, isPaneReady, isRunReady, isRunRunning, isTicketRunning, isWaitingReport } from "./runs";
import { SendBoxState } from "./useSendBox";

const CLOCK_MS = 30_000;

function useClock() {
  const [, setTick] = useState(0);
  useEffect(() => {
    const timer = setInterval(() => setTick((tick) => tick + 1), CLOCK_MS);
    return () => clearInterval(timer);
  }, []);
}

interface HomeProps {
  box: SendBoxState;
  hasSheet: boolean;
  status: Status | null;
  sessions: Session[];
  tickets: Session[];
  needs: Session[];
  panes: HerdrPane[];
  reports: number;
  auditPlaces: number;
  projects: Project[] | null;
  buttons: TaskButton[] | null;
  isButtonsFailed: boolean;
  reminders: Reminder[] | null;
  groupNames: Map<number, string>;
  onPressed: (button: TaskButton, answer: PressAnswer) => void;
  onOpenAudit: () => void;
  onEditButton: (button: TaskButton) => void;
  onNewButton: () => void;
  onOpenRun: (session: Session) => void;
  onOpenPane: (pane: HerdrPane) => void;
  onOpenSession: (id: number) => void;
  onChanged: () => void;
  onToast: (text: string) => void;
}

export default function Home({
  box,
  hasSheet,
  status,
  sessions,
  tickets,
  needs,
  panes,
  reports,
  auditPlaces,
  projects,
  buttons,
  isButtonsFailed,
  reminders,
  groupNames,
  onPressed,
  onOpenAudit,
  onEditButton,
  onNewButton,
  onOpenRun,
  onOpenPane,
  onOpenSession,
  onChanged,
  onToast,
}: HomeProps) {
  useClock();
  const needingPanes = panes.filter(isPaneNeedingYou);
  const readyRuns = sessions.filter((session) => isRunReady(session) && !isWaitingReport(session));
  const readyPanes = panes.filter(isPaneReady);
  const runningRuns = sessions.filter(isRunRunning);
  const runningTickets = tickets.filter(isTicketRunning);
  const runningPanes = panes.filter((pane) => !isPaneNeedingYou(pane) && !isPaneReady(pane));
  const queuedTickets = tickets.filter((ticket) => ticket.queued && !ticket.stopped);
  const hasNoWork =
    reports === 0 && [needs, needingPanes, readyRuns, readyPanes, runningRuns, runningTickets, runningPanes, queuedTickets].every((list) => list.length === 0);

  return (
    <>
      <h1 className="sr-only">Agents</h1>
      <div className="scroll">
        <div className="agent-list">
          {status === null ? (
            <div className="agent-wait" aria-hidden="true">
              <div className="skel" />
              <div className="skel" />
              <div className="skel" />
            </div>
          ) : (
            <>
              <HomeNeeds
                needs={needs}
                panes={needingPanes}
                reports={reports}
                projects={projects}
                groupNames={groupNames}
                onOpenAudit={onOpenAudit}
                onOpenRun={onOpenRun}
                onOpenPane={onOpenPane}
                onOpenSession={onOpenSession}
                onChanged={onChanged}
                onToast={onToast}
              />
              <ReadyToRead
                runs={readyRuns}
                panes={readyPanes}
                projects={projects}
                onOpenRun={onOpenRun}
                onOpenPane={onOpenPane}
                onChanged={onChanged}
                onToast={onToast}
              />
              <RunningList
                runs={runningRuns}
                tickets={runningTickets}
                panes={runningPanes}
                projects={projects}
                groupNames={groupNames}
                onOpenRun={onOpenRun}
                onOpenPane={onOpenPane}
                onOpenSession={onOpenSession}
              />
              <QueuedList tickets={queuedTickets} status={status} groupNames={groupNames} onOpenSession={onOpenSession} />
              {hasNoWork && <p className="empty agent-none">No agent is working. Write what the next one should do.</p>}
            </>
          )}
          <Reminders reminders={reminders} onChanged={onChanged} />
        </div>
      </div>
      <section className="command-area" aria-label="Start an Agent">
        <SendBox box={box} projects={projects} sessions={sessions} hasSheet={hasSheet} />
        <ButtonCards
          buttons={buttons}
          isFailed={isButtonsFailed}
          sessions={sessions}
          auditPlaces={auditPlaces}
          onPressed={onPressed}
          onOpenAudit={onOpenAudit}
          onEdit={onEditButton}
          onNew={onNewButton}
        />
      </section>
    </>
  );
}
