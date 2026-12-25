import { useEffect, useState } from "react";
import ButtonCards, { PressAnswer } from "./ButtonCards";
import HomeNeeds from "./HomeNeeds";
import ReadyToRead from "./ReadyToRead";
import Reminders from "./Reminders";
import RunningList from "./RunningList";
import { RunView } from "./RunSheet";
import ScreenHead from "./ScreenHead";
import SendBox from "./SendBox";
import { HerdrPane, Project, Reminder, Session, TaskButton } from "./api";
import { formatNow } from "./moments";
import { isPaneNeedingYou, isPaneReady, isRunReady, isRunRunning, isWaitingReport } from "./runs";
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
  isLoaded: boolean;
  sessions: Session[];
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
  onOpenRun: (session: Session, view: RunView) => void;
  onOpenPane: (pane: HerdrPane) => void;
  onOpenSession: (id: number) => void;
  onChanged: () => void;
  onToast: (text: string) => void;
}

export default function Home({
  box,
  hasSheet,
  isLoaded,
  sessions,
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
  const runningRuns = sessions.filter(isRunRunning);
  const needingPanes = panes.filter(isPaneNeedingYou);
  const counts = isLoaded ? ` · ${needs.length + needingPanes.length + (reports > 0 ? 1 : 0)} need you · ${runningRuns.length} running` : "";

  return (
    <div className="screen home">
      <ScreenHead title="Home" subtitle={`${formatNow()}${counts}`} />
      <div className="home-column">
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
        <RunningList
          runs={isLoaded ? runningRuns : null}
          panes={panes.filter((pane) => !isPaneNeedingYou(pane) && !isPaneReady(pane))}
          projects={projects}
          onOpenRun={(session) => onOpenRun(session, "terminal")}
          onOpenPane={onOpenPane}
        />
      </div>
      <div className="home-column">
        <HomeNeeds
          needs={isLoaded ? needs : null}
          panes={needingPanes}
          reports={reports}
          projects={projects}
          groupNames={groupNames}
          onOpenAudit={onOpenAudit}
          onOpenRun={(session) => onOpenRun(session, "terminal")}
          onOpenPane={onOpenPane}
          onOpenSession={onOpenSession}
          onChanged={onChanged}
          onToast={onToast}
        />
        <ReadyToRead
          runs={isLoaded ? sessions.filter((session) => isRunReady(session) && !isWaitingReport(session)) : null}
          panes={panes.filter(isPaneReady)}
          projects={projects}
          onOpenRun={(session) => onOpenRun(session, "overview")}
          onOpenPane={onOpenPane}
          onChanged={onChanged}
          onToast={onToast}
        />
        <Reminders reminders={reminders} onChanged={onChanged} />
      </div>
    </div>
  );
}
