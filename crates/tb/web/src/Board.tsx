import { Group, Job, PHASES, PHASE_LABELS, Session } from "./api";

interface BoardProps {
  sessions: Session[];
  groups: Group[];
  jobs: Job[];
  selectedSessionId: number | null;
  onSelect: (sessionId: number) => void;
}

interface CardProps {
  session: Session;
  groupName: string;
  job: Job | undefined;
  selected: boolean;
  onSelect: (sessionId: number) => void;
}

function getLiveState(session: Session): { label: string; hue: string } | null {
  if (session.waiting) return { label: "Waiting", hue: "hue-peach" };
  if (session.state === null) return null;
  if (session.state === "working") return { label: "Working", hue: "hue-mint" };
  return { label: "Idle", hue: "hue-gray" };
}

function Card({ session, groupName, job, selected, onSelect }: CardProps) {
  const liveState = getLiveState(session);
  return (
    <button
      type="button"
      className="card session-card"
      data-testid={`card-${session.id}`}
      data-waiting={String(session.waiting)}
      aria-pressed={selected}
      onClick={() => onSelect(session.id)}
    >
      <span className="cell-title">{session.title}</span>
      <span className="t-footnote subtle">{groupName}</span>
      <span className="card-pills">
        {liveState && <span className={`pill ${liveState.hue}`}>{liveState.label}</span>}
        {session.job_id !== null && (
          <span className="pill hue-sky">
            {job ? `${job.title} ${job.parts_final}/${job.parts_total}` : `Job ${session.job_id}`}
          </span>
        )}
        {session.queued && <span className="pill hue-butter">Queued</span>}
      </span>
      {session.error && <span className="err">{session.error}</span>}
    </button>
  );
}

export default function Board({ sessions, groups, jobs, selectedSessionId, onSelect }: BoardProps) {
  const groupNames = new Map(groups.map((group) => [group.id, group.name]));
  const jobsById = new Map(jobs.map((job) => [job.id, job]));

  return (
    <div className="board" data-testid="board">
      {PHASES.map((phase) => {
        const inPhase = sessions.filter((session) => session.phase === phase);
        return (
          <section key={phase} className="column" data-testid={`column-${phase}`}>
            <div className="column-head">
              <h2 className="t-headline">{PHASE_LABELS[phase]}</h2>
              <span className="t-footnote subtle num">{inPhase.length}</span>
            </div>
            {inPhase.length === 0 && <p className="t-footnote subtle">Nothing here</p>}
            {inPhase.map((session) => (
              <Card
                key={session.id}
                session={session}
                groupName={groupNames.get(session.group_id) ?? ""}
                job={session.job_id === null ? undefined : jobsById.get(session.job_id)}
                selected={session.id === selectedSessionId}
                onSelect={onSelect}
              />
            ))}
          </section>
        );
      })}
    </div>
  );
}
