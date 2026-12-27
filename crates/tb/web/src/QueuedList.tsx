import AgentRow, { AgentGroup } from "./AgentRow";
import { getQueueReason } from "./Board";
import { Session, Status } from "./api";

interface QueuedListProps {
  tickets: Session[];
  status: Status;
  groupNames: Map<number, string>;
  onOpenSession: (id: number) => void;
}

export default function QueuedList({ tickets, status, groupNames, onOpenSession }: QueuedListProps) {
  return (
    <AgentGroup name="Queued" count={tickets.length}>
      {tickets.map((ticket) => (
        <AgentRow
          key={ticket.id}
          testId={`agent-${ticket.id}`}
          look="queued"
          title={ticket.title}
          text={getQueueReason(ticket, status) ?? ticket.error ?? "Waits for its turn"}
          project={groupNames.get(ticket.group_id)}
          onOpen={() => onOpenSession(ticket.id)}
        />
      ))}
    </AgentGroup>
  );
}
