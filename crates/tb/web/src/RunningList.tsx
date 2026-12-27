import AgentRow, { AgentGroup } from "./AgentRow";
import { getActivityLine } from "./Board";
import { HerdrPane, PHASE_LABELS, Project, Session } from "./api";
import { getWatchingText } from "./family";
import { getPaneLabel, getPaneLook, getPaneTitle, getProjectName, getRunDoing, getRunLabel, getRunLook, getRunProject, getTicketLook } from "./runs";

interface RunningListProps {
  runs: Session[];
  tickets: Session[];
  panes: HerdrPane[];
  projects: Project[] | null;
  groupNames: Map<number, string>;
  onOpenRun: (session: Session) => void;
  onOpenPane: (pane: HerdrPane) => void;
  onOpenSession: (id: number) => void;
}

export default function RunningList({ runs, tickets, panes, projects, groupNames, onOpenRun, onOpenPane, onOpenSession }: RunningListProps) {
  return (
    <AgentGroup name="Running" count={runs.length + tickets.length + panes.length} spokenEmpty="Nothing runs now.">
      {runs.map((session) => {
        const doing = getRunDoing(session);
        return (
          <AgentRow
            key={session.id}
            testId={`run-${session.id}`}
            look={getRunLook(session)}
            lastStepAt={session.activity?.at}
            title={session.title}
            text={doing ?? getRunLabel(session)}
            isLive={doing !== null}
            project={getRunProject(projects, session)}
            ramMb={session.ram_mb}
            since={session.started_at ?? session.created_at}
            onOpen={() => onOpenRun(session)}
          />
        );
      })}
      {tickets.map((ticket) => {
        const doing = getWatchingText(ticket) ?? getActivityLine(ticket);
        return (
          <AgentRow
            key={ticket.id}
            testId={`agent-${ticket.id}`}
            look={getTicketLook(ticket)}
            lastStepAt={ticket.activity?.at}
            title={ticket.title}
            text={doing ?? PHASE_LABELS[ticket.phase]}
            isLive={doing !== null}
            project={groupNames.get(ticket.group_id)}
            ramMb={ticket.ram_mb}
            since={ticket.started_at ?? ticket.created_at}
            onOpen={() => onOpenSession(ticket.id)}
          />
        );
      })}
      {panes.map((pane) => (
        <AgentRow
          key={pane.pane}
          testId={`pane-${pane.pane}`}
          look={getPaneLook(pane)}
          title={getPaneTitle(pane)}
          text={pane.verdict?.text ?? getPaneLabel(pane)}
          project={getProjectName(projects, pane.project_id, pane.cwd)}
          ramMb={pane.ram_mb}
          since={pane.started_at}
          onOpen={() => onOpenPane(pane)}
        />
      ))}
    </AgentGroup>
  );
}
